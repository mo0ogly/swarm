"""External delivery storage in the local launcher: refusal, control and recovery.

The compiler, the isolated probe and, for the healthy cases only, the mounted
volume are explicit doubles. Refusals run the real admission in
`delivery_storage.admitted_evidence` against a private HOME whose policy names
a directory that is not a mount point, so no workstation volume is needed and
none is touched. This proves placement decisions of `swarm.sh` and `build.sh`, neither a
native build nor the identity of a real disk.
"""
from fixture_area import fixture_area
import contextlib
import hashlib
import importlib.util
import io
import json
import os
from pathlib import Path
import runpy
import sys
import tarfile
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

SOURCE = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(SOURCE / 'tools'), str(SOURCE / 'tools/verification')]
import delivery_storage
import swarm_local as local
import swarm_version as version

BUILDER_SPEC = importlib.util.spec_from_file_location('external_builder', SOURCE / 'tools/rust-migration/build_native.py')
builder = importlib.util.module_from_spec(BUILDER_SPEC)
BUILDER_SPEC.loader.exec_module(builder)

NOTES = {'summary': {'fr': 'Essai', 'en': 'Test'}, 'items': [{'fr': 'Essai', 'en': 'Test'}]}


def sha(path):
    """Hash complete fixture bytes."""
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def publish(path, value):
    """Write fixture text or bytes; IO errors propagate."""
    Path(path).write_bytes(value.encode() if isinstance(value, str) else value)


class Launcher:
    """One disposable checkout, private HOME and volume directory."""

    def __init__(self, area):
        """Create the three directories and an installed image that must never change."""
        self.home, self.volume, self.root = area / 'home', area / 'volume', area / 'checkout'
        self.policy = self.home / '.config/swarm/recipe-storage.json'
        self.policy.parent.mkdir(parents=True)
        (self.volume / 'swarm-evidence').mkdir(parents=True)
        (self.root / 'deploy').mkdir(parents=True)
        self.binary = self.root / 'bin/swarm-local'
        self.binary.parent.mkdir()
        self.binary.write_bytes(b'INSTALLED')
        publish(self.root / 'version_history.json', json.dumps({'releases': [], 'local_changes': NOTES}))
        self.target = self.volume / 'target'
        self.revision = 0
        self.builds = []
        self.probes = []
        self.late_change = False
        self.writable = self.local_space = True
        self.on_admission = None
        self.during_build = None

    def declare(self):
        """Declare the volume as the operator does; here it is not a mount point."""
        publish(self.policy, json.dumps({
            'schema_version': 1, 'mountpoint': str(self.volume), 'uuid': 'fixture',
            'fstype': 'ext4', 'minimum_free_bytes': 1}))

    def build(self, source, out, target, label):
        """Write a complete inert qualification where the real builder would."""
        self.builds.append(out)
        profile = out / 'profile'
        profile.mkdir(parents=True)
        raw = f'IMAGE-{self.revision}'.encode()
        if self.late_change:
            raw += b' ' + label.encode()
        digest = hashlib.sha256(raw).hexdigest()
        frozen = delivery_storage.frozen_path(source, profile, digest)
        frozen.parent.mkdir(parents=True, exist_ok=True)
        frozen.write_bytes(raw)
        publish(profile / 'after.json', json.dumps(self.inputs()))
        archive = profile / 'effective-sources.tar.gz'
        with tarfile.open(archive, 'w:gz') as bundle:
            bundle.add(source / 'version_history.json', arcname='version_history.json')
        metadata = {'version': label}
        publish(profile / 'result.json', json.dumps({
            'status': 'VERIFIED_DEFAULT_NATIVE_PROFILE', 'sha256': digest,
            'binary': str(frozen), 'all_core_features_empty': True, 'all_core_test_false': True,
            'no_fixture_feature': True, 'actual_dependencies_stable': True,
            'native_build_metadata': {'present': True, 'sha256': digest},
            'effective_sources_archived': {'sha256': sha(archive), 'all_members_verified': True}}))
        built = {'status': 'VERIFIED_NATIVE_CANDIDATE', 'binary': str(frozen), 'sha256': digest,
                 'profile': str(profile / 'result.json'), 'metadata': metadata, 'metadata_sha256': digest}
        publish(out / 'result.json', json.dumps(built))
        if self.during_build:
            self.during_build(out.parent)
        return built

    def inputs(self):
        """Return the only effective input of the inert build."""
        return {'version_history.json': sha(self.root / 'version_history.json')}

    def identity(self, _source, effective=None):
        """Return a source identity that changes with the fixture revision.

        With `late_change`, the new revision is only observed after a build, as
        when the real dependency graph differs from the predicted one.
        """
        if self.late_change and effective and len(self.builds) == self.late_change:
            return 'source-previous', self.inputs()
        return ('delivery' if effective == {} else f'source-{self.revision}'), self.inputs()

    def probe(self, candidate, _label, _notes, _metadata=None, *, probe_area=None):
        """Record where the isolated probe may write; execute nothing."""
        self.probes.append(probe_area)

    @contextlib.contextmanager
    def doubles(self, mounted=False, saved_target=False):
        """Install the doubles; `mounted` also replaces the volume observation.

        `saved_target` removes the environment override, leaving only the
        persisted launcher setting or the default target.
        """
        profile = SimpleNamespace(digest=sha, publish=publish)
        builder = SimpleNamespace(profile=profile, build=self.build, release=lambda _label: True)
        environment = {k: v for k, v in os.environ.items() if k != 'SWARM_VERSION'}
        environment.update(HOME=str(self.home), SWARM_RUST_TARGET_DIR=str(self.target))
        if saved_target:
            del environment['SWARM_RUST_TARGET_DIR']

        def admitted(_source, path=None, *, writable=False, local_reserve=True):
            """Stand in for a healthy mounted volume; keep the real placement rule."""
            if self.on_admission:
                self.on_admission()
            path = self.volume / 'swarm-evidence' if path is None else Path(path)
            if not path.is_relative_to(self.volume):
                raise ValueError(f'delivery-evidence-outside-external-volume: {path}')
            if writable and not self.writable:
                raise PermissionError(f'delivery-evidence-not-writable: {path}')
            if writable and local_reserve and not self.local_space:
                raise OSError('delivery-storage-free-reserve: local')
            return self.volume, path

        with contextlib.ExitStack() as stack:
            stack.enter_context(patch.dict(os.environ, environment, clear=True))
            stack.enter_context(patch.object(version, 'native_builder', return_value=builder))
            stack.enter_context(patch.object(version, 'source_identity', side_effect=self.identity))
            stack.enter_context(patch.object(version, 'verify_candidate', side_effect=self.probe))
            # No registered worktree of this repository may influence retirement.
            stack.enter_context(patch.object(delivery_storage, 'protected_candidate', return_value=False))
            if mounted:
                stack.enter_context(patch.object(delivery_storage, 'admitted_evidence', side_effect=admitted))
            stack.enter_context(contextlib.redirect_stdout(io.StringIO()))
            yield

    def prepare(self, mounted=False):
        """Run the real preparation under the doubles."""
        with self.doubles(mounted):
            return version.prepare(self.root, self.binary)

    def build_sh(self, *extra, mounted=False, target=None, saved_target=False):
        """Run the `build.sh` entry point for one output path; return its channels."""
        target = self.target if target is None else target
        explicit = [] if saved_target else ['--target-dir', str(target)]
        out, err = io.StringIO(), io.StringIO()
        with self.doubles(mounted, saved_target), patch.object(builder, 'build', side_effect=self.build):
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                builder.main(['--root', str(self.root), *explicit,
                              '--install-candidate', str(self.root / 'bin/built'), *extra])
        return out.getvalue(), err.getvalue()

    def launch_build(self, drift=False, mounted=True, action=('build',), refusal='pair'):
        """Run the real `swarm.sh build` caller beside an inert owned server.

        Process ownership, the version observations, the assertion pair check,
        the stop and the port probe are doubled. `drift` changes the active image
        between both captures, which must refuse. `refusal` names the one stage
        that fails: `pair`, `stop`, or any other value for the occupied port.
        """
        seen = ({'binary': {'version': 'v0.0.1-dev.1'}}, sha(self.binary))
        after = (seen[0], 'f' * 64) if drift else seen
        argv = ['swarm_local.py', *action, '--no-open', '--root', str(self.home / 'project'), '--binary', str(self.binary)]
        with self.doubles(mounted), contextlib.ExitStack() as stack:
            stack.enter_context(patch.object(local, 'SOURCE', self.root))
            stack.enter_context(patch.object(local, 'owned', return_value=True))
            stack.enter_context(patch.object(local, 'owned_running_version', side_effect=[seen, after]))
            stages = {'pair': 'require_matching_assertion_pair', 'stop': 'stop'}
            for stage, name in stages.items():
                error = RuntimeError(stage + ' refused') if stage == refusal else None
                stack.enter_context(patch.object(local, name, side_effect=error))
            port = stack.enter_context(patch.object(local.socket, 'socket'))
            port.return_value.__enter__.return_value.connect_ex.return_value = 0
            stack.enter_context(patch.object(local.os, 'umask'))
            stack.enter_context(patch.object(sys, 'argv', argv))
            return local.main()

    def staged(self):
        """List the local candidates waiting next to the installed image."""
        return sorted(p for p in self.binary.parent.iterdir() if '.candidate-' in p.name)

    def record(self):
        """Read the published delivery record."""
        return json.loads((self.root / 'deploy/local-build.json').read_bytes())

    def untouched(self, test):
        """Require no build, no local receipt, no candidate and the same installed image."""
        test.assertEqual(self.builds, [])
        test.assertFalse((self.root / '.cache').exists())
        test.assertFalse((self.root / 'deploy/local-build.json').exists())
        test.assertEqual([p.name for p in self.binary.parent.iterdir()], [self.binary.name])
        test.assertEqual(self.binary.read_bytes(), b'INSTALLED')


class ExternalStorage(unittest.TestCase):
    """A declared volume is mandatory; an undeclared one keeps the public launcher usable."""

    def setUp(self):
        """Allocate one owned fixture per test."""
        temporary = tempfile.TemporaryDirectory(prefix='external-storage-', dir=fixture_area())
        self.addCleanup(temporary.cleanup)
        self.fixture = Launcher(Path(temporary.name))

    def test_declared_but_absent_volume_refuses_before_any_build(self):
        """The original defect: receipts went to the checkout although a volume was declared."""
        self.fixture.declare()
        with self.assertRaisesRegex(FileNotFoundError, 'delivery-storage-mount-unavailable'):
            self.fixture.prepare()
        self.fixture.untouched(self)

    def test_unreadable_policy_is_never_read_as_absent(self):
        """A dangling link or malformed document declares a volume and refuses.

        The Cargo target stays in the checkout, so the declaration alone decides.
        """
        self.fixture.target = self.fixture.root / '.cache/rust-build-local'
        self.fixture.policy.symlink_to(self.fixture.home / 'missing.json')
        with self.assertRaises(FileNotFoundError):
            self.fixture.prepare()
        self.fixture.policy.unlink()
        publish(self.fixture.policy, '{}')
        with self.assertRaisesRegex(ValueError, 'delivery-storage-policy-invalid'):
            self.fixture.prepare()
        self.fixture.untouched(self)

    def test_local_target_refuses_when_a_volume_is_declared(self):
        """The default Cargo target in the checkout is not a silent fallback."""
        self.fixture.declare()
        self.fixture.target = self.fixture.root / '.cache/rust-build-local'
        with self.assertRaisesRegex(ValueError, 'delivery-target-outside-external-volume'):
            self.fixture.prepare(mounted=True)
        self.fixture.untouched(self)

    def test_external_target_without_policy_refuses(self):
        """Losing the declaration does not move an external delivery back to the checkout."""
        with self.assertRaises(FileNotFoundError):
            self.fixture.prepare()
        self.fixture.untouched(self)

    def test_healthy_volume_receives_every_output(self):
        """Control: receipts, image and probe area are external; the checkout gets none."""
        fixture = self.fixture
        fixture.declare()
        first, state = fixture.prepare(mounted=True)
        evidence = Path(state['evidence'])
        self.assertEqual(state['delivery_storage'], 'external-v1')
        self.assertTrue(evidence.is_relative_to(fixture.volume / 'swarm-evidence'))
        self.assertEqual(fixture.probes, [evidence])
        self.assertFalse((fixture.root / '.cache').exists())
        with fixture.doubles(mounted=True):
            self.assertEqual(version._read_prepared(fixture.root, state['binary_sha256'])[2], b'IMAGE-0')
        fixture.revision = 1
        second, _ = fixture.prepare(mounted=True)
        self.assertEqual((first.read_bytes(), second.read_bytes()), (b'IMAGE-0', b'IMAGE-1'))
        self.assertEqual((evidence / 'build/profile' / ('swarm-rust-' + state['binary_sha256'])).read_bytes(), b'IMAGE-0')
        self.assertEqual(fixture.binary.read_bytes(), b'INSTALLED')

    def test_absent_volume_refuses_then_recovers(self):
        """The refusal leaves nothing behind that would prevent the next preparation."""
        self.fixture.declare()
        with self.assertRaises(FileNotFoundError):
            self.fixture.prepare()
        self.fixture.untouched(self)
        candidate, _ = self.fixture.prepare(mounted=True)
        self.assertEqual(candidate.read_bytes(), b'IMAGE-0')

    def test_external_receipt_never_falls_back_to_a_local_rebuild(self):
        """An external predecessor keeps the requirement when the declaration disappears."""
        fixture = self.fixture
        fixture.declare()
        candidate, _ = fixture.prepare(mounted=True)
        fixture.policy.unlink()
        fixture.revision = 1
        fixture.target = fixture.root / '.cache/rust-build-local'
        with self.assertRaises(FileNotFoundError):
            fixture.prepare()
        self.assertEqual(len(fixture.builds), 1)
        self.assertFalse((fixture.root / '.cache').exists())
        self.assertEqual(candidate.read_bytes(), b'IMAGE-0')

    def test_moved_external_image_or_receipt_refuses(self):
        """A recorded image outside its own receipt is refused, after a valid control."""
        fixture = self.fixture
        fixture.declare()
        _, state = fixture.prepare(mounted=True)
        result = Path(state['evidence']) / 'build/result.json'
        original = result.read_bytes()
        record = fixture.root / 'deploy/local-build.json'
        with fixture.doubles(mounted=True):
            version._read_prepared(fixture.root, state['binary_sha256'])
            copy = fixture.root / 'copied-image'
            copy.write_bytes(b'IMAGE-0')
            publish(result, json.dumps({**json.loads(original), 'binary': str(copy)}))
            with self.assertRaisesRegex(ValueError, 'prepared-build-external-artifact-mismatch'):
                version._read_prepared(fixture.root, state['binary_sha256'])
            publish(result, original)
            publish(record, json.dumps({**state, 'build_result': '../elsewhere'}))
            with self.assertRaisesRegex(ValueError, 'prepared-build-result-path-invalid'):
                version._read_prepared(fixture.root, state['binary_sha256'])
            publish(record, json.dumps({**state, 'evidence': str(fixture.root)}))
            with self.assertRaisesRegex(ValueError, 'delivery-evidence-outside-external-volume'):
                version._read_prepared(fixture.root, state['binary_sha256'])

    def test_selected_build_is_probed_on_the_volume_or_refused(self):
        """`--prepared-build` stages nothing when the declared volume is missing."""
        fixture = self.fixture
        fixture.declare()
        _, state = fixture.prepare(mounted=True)
        staged = sorted(p.name for p in fixture.binary.parent.iterdir())
        with fixture.doubles():
            with self.assertRaisesRegex(FileNotFoundError, 'delivery-storage-mount-unavailable'):
                version.prepare_recorded(fixture.root, fixture.binary, state['binary_sha256'])
        self.assertEqual(sorted(p.name for p in fixture.binary.parent.iterdir()), staged)
        with fixture.doubles(mounted=True):
            version.prepare_recorded(fixture.root, fixture.binary, state['binary_sha256'])
        self.assertTrue(fixture.probes[-1].is_relative_to(fixture.volume))

    def test_inaccessible_declaration_refuses_for_both_launchers(self):
        """A closed directory, a dangling or looping parent is not an absence."""
        fixture = self.fixture
        fixture.target = fixture.root / '.cache/rust-build-local'
        folder = fixture.policy.parent

        def refuse(case):
            """Require both entry points to refuse without any effect."""
            for run in (fixture.prepare, fixture.build_sh):
                with self.subTest(case=case, run=run.__name__):
                    with self.assertRaisesRegex(ValueError, 'delivery-storage-policy-unreadable'):
                        run()
                    fixture.untouched(self)

        fixture.declare()
        if os.getuid():
            folder.chmod(0)
            try:
                refuse('closed directory')
            finally:
                folder.chmod(0o700)
        fixture.policy.unlink()
        folder.rmdir()
        folder.symlink_to(fixture.home / 'unmounted/swarm')
        refuse('dangling parent')
        folder.unlink()
        folder.symlink_to(folder.name)
        refuse('looping parent')
        folder.unlink()
        fixture.prepare()
        self.assertEqual(len(fixture.builds), 1)

    def test_build_sh_reads_the_same_history_and_saved_target(self):
        """Neither an external predecessor nor a saved target is ignored."""
        fixture = self.fixture
        settings = fixture.root / 'deploy/local-web.json'
        publish(settings, json.dumps({'rust_target_dir': str(fixture.target)}))
        with self.assertRaises(FileNotFoundError):
            fixture.build_sh(saved_target=True)
        fixture.untouched(self)
        local_target = fixture.root / '.cache/rust-build-local'
        fixture.build_sh(target=local_target)
        self.assertEqual(len(fixture.builds), 1)
        settings.unlink()
        fixture.declare()
        fixture.prepare(mounted=True)
        fixture.policy.unlink()
        with self.assertRaises(FileNotFoundError):
            fixture.build_sh(saved_target=True)
        self.assertEqual(len(fixture.builds), 2)

    def test_failed_publication_removes_only_an_unrecorded_candidate(self):
        """Disk-full before the rename leaves no orphan; afterwards the image stays."""
        fixture = self.fixture
        fixture.declare()
        for visible in (False, True):
            def failing(path, value):
                """Fail only the record publication, before or after it is visible."""
                if Path(path).name != 'local-build.json':
                    return publish(path, value)
                if visible:
                    publish(path, value)
                raise OSError('disk full')

            with self.subTest(visible=visible), fixture.doubles(mounted=True):
                builder_double = version.native_builder(fixture.root)
                with patch.object(builder_double.profile, 'publish', failing):
                    with self.assertRaisesRegex(OSError, 'disk full'):
                        version.prepare(fixture.root, fixture.binary)
                staged = [p for p in fixture.binary.parent.iterdir() if p != fixture.binary]
                self.assertEqual(len(staged), int(visible))
                if visible:
                    self.assertEqual(fixture.record()['artifact'], str(staged[0]))

    def test_late_refusal_keeps_the_recorded_candidate_and_its_predecessor(self):
        """The caller decides first; only an accepted delivery retires anything."""
        fixture = self.fixture
        fixture.declare()
        self.assertEqual(fixture.launch_build(), 0)
        first = Path(fixture.record()['artifact'])
        with self.assertRaisesRegex(RuntimeError, 'Active engine image changed'):
            fixture.launch_build(drift=True)
        self.assertEqual((len(fixture.builds), first.read_bytes()), (1, b'IMAGE-0'))
        fixture.revision = 1
        with self.assertRaisesRegex(RuntimeError, 'Active engine image changed'):
            fixture.launch_build(drift=True)
        second = Path(fixture.record()['artifact'])
        self.assertEqual((first.read_bytes(), second.read_bytes()), (b'IMAGE-0', b'IMAGE-1'))
        fixture.revision = 2
        self.assertEqual(fixture.launch_build(), 0)
        self.assertEqual(fixture.staged(), [Path(fixture.record()['artifact'])])
        self.assertEqual(fixture.staged()[0].read_bytes(), b'IMAGE-2')
        self.assertEqual(fixture.binary.read_bytes(), b'INSTALLED')

    def test_retirement_failure_does_not_fail_an_accepted_delivery(self):
        """A cleanup problem is reported; the accepted candidate stays usable."""
        fixture = self.fixture
        fixture.declare()
        fixture.launch_build()
        fixture.revision = 1
        errors = io.StringIO()
        with patch.object(delivery_storage, 'retire_previous', side_effect=OSError('receipt write failed')):
            with contextlib.redirect_stderr(errors):
                self.assertEqual(fixture.launch_build(), 0)
        self.assertIn('receipt write failed', errors.getvalue())
        self.assertEqual(Path(fixture.record()['artifact']).read_bytes(), b'IMAGE-1')

    def test_altered_external_image_protects_the_local_candidate(self):
        """The local copy is kept when its external image no longer matches."""
        fixture = self.fixture
        fixture.declare()
        _, previous = fixture.prepare(mounted=True)
        fixture.revision = 1
        _, state = fixture.prepare(mounted=True)
        image = Path(previous['evidence']) / 'build/profile' / ('swarm-rust-' + previous['binary_sha256'])
        image.write_bytes(b'ALTERED')
        with fixture.doubles(mounted=True):
            outcome, = version.retire_superseded(fixture.root, fixture.binary, state)
        self.assertEqual(Path(previous['artifact']).read_bytes(), b'IMAGE-0')
        written, = Path(state['evidence']).glob('superseded-*-outcome.json')
        self.assertEqual(json.loads(written.read_bytes()), outcome)
        self.assertEqual((outcome['status'], outcome['reason']), ('retained', 'superseded-archive-mismatch'))

    def test_reference_check_resolves_links_and_refuses_a_malformed_neighbour(self):
        """A linked bin directory hides nothing; an unreadable neighbour is not a no."""
        fixture = self.fixture
        candidate = fixture.binary.with_name('swarm-local.candidate-abcdefgh')
        candidate.write_bytes(b'IMAGE')
        linked = fixture.root / 'linked'
        linked.symlink_to(candidate.parent)
        record = fixture.root / 'deploy/local-build.json'
        listing = f'worktree {fixture.root}\0'
        with patch.object(delivery_storage.subprocess, 'check_output', return_value=listing):
            self.assertFalse(delivery_storage.protected_candidate(fixture.root, candidate))
            publish(record, json.dumps({'artifact': str(candidate)}))
            self.assertTrue(delivery_storage.protected_candidate(fixture.root, linked / candidate.name))
            publish(record, '[]')
            with self.assertRaisesRegex(ValueError, 'delivery-record-invalid'):
                delivery_storage.protected_candidate(fixture.root, candidate)

    def test_corrected_number_build_is_the_one_read_back(self):
        """A changed dependency graph needs a second build; its image is selected."""
        fixture = self.fixture
        fixture.declare()
        fixture.prepare(mounted=True)
        fixture.revision, fixture.late_change = 1, len(fixture.builds)
        previous = fixture.record()
        previous['source_digest'] = 'source-previous'
        publish(fixture.root / 'deploy/local-build.json', json.dumps(previous))
        _, state = fixture.prepare(mounted=True)
        self.assertEqual((state['build_result'], len(fixture.builds)), ('corrected-number', 3))
        with fixture.doubles(mounted=True):
            image = version._read_prepared(fixture.root, state['binary_sha256'])[2]
        self.assertEqual(image, b'IMAGE-1 ' + state['version'].encode())

    def test_record_copied_to_another_checkout_refuses(self):
        """An external record belongs to the checkout that produced it."""
        fixture = self.fixture
        fixture.declare()
        _, state = fixture.prepare(mounted=True)
        other = fixture.root.with_name('other')
        (other / 'deploy').mkdir(parents=True)
        publish(other / 'deploy/local-build.json', json.dumps(state))
        with fixture.doubles(mounted=True):
            with self.assertRaisesRegex(ValueError, 'prepared-build-evidence-outside-source'):
                version._read_prepared(other, state['binary_sha256'])
            legacy = {k: v for k, v in state.items() if k != 'source'}
            publish(fixture.root / 'deploy/local-build.json', json.dumps(legacy))
            version._read_prepared(fixture.root, state['binary_sha256'])

    def test_volume_lost_during_the_probe_publishes_nothing(self):
        """Receipts must still be there when the record starts naming them."""
        fixture = self.fixture
        fixture.declare()
        with fixture.doubles(mounted=True):
            def lose(*_args, **_kwargs):
                """Make every later observation of the volume fail."""
                delivery_storage.admitted_evidence.side_effect = FileNotFoundError('volume lost')

            with patch.object(version, 'verify_candidate', side_effect=lose):
                with self.assertRaisesRegex(FileNotFoundError, 'volume lost'):
                    version.prepare(fixture.root, fixture.binary)
        self.assertFalse((fixture.root / 'deploy/local-build.json').exists())
        self.assertEqual(list(fixture.binary.parent.iterdir()), [fixture.binary])

    def test_volume_stays_open_until_the_probe_has_finished(self):
        """An ordinary unmount is refused while children still use the volume."""
        fixture = self.fixture
        fixture.declare()
        held = []

        def observe(*_args, probe_area, **_kwargs):
            """List this process's descriptors inside the volume."""
            for name in os.listdir('/proc/self/fd'):
                with contextlib.suppress(OSError):
                    held.append(os.readlink('/proc/self/fd/' + name))

        with fixture.doubles(mounted=True), patch.object(version, 'verify_candidate', side_effect=observe):
            _, state = version.prepare(fixture.root, fixture.binary)
            self.assertLessEqual({str(fixture.volume), state['evidence']}, set(held))
            held.clear()
            version.prepare_recorded(fixture.root, fixture.binary, state['binary_sha256'])
            self.assertIn(str(fixture.volume), held)

    def test_declaring_a_volume_later_keeps_reuse_but_moves_new_outputs(self):
        """Reusing an unchanged local build writes nothing; the next build is external."""
        fixture = self.fixture
        fixture.target = fixture.root / '.cache/rust-build-local'
        first, state = fixture.prepare()
        fixture.declare()
        self.assertEqual(fixture.prepare(), (first, state))
        self.assertEqual(len(fixture.builds), 1)
        fixture.revision = 1
        with self.assertRaises(FileNotFoundError):
            fixture.prepare()
        fixture.target = fixture.volume / 'target'
        _, state = fixture.prepare(mounted=True)
        self.assertTrue(Path(state['evidence']).is_relative_to(fixture.volume))

    def test_refused_candidates_are_all_retired_by_the_next_acceptance(self):
        """Repeated late refusals cannot fill the local disk, in either mode."""
        for mounted in (True, False):
            with self.subTest(external=mounted), tempfile.TemporaryDirectory(dir=fixture_area()) as area:
                fixture = Launcher(Path(area))
                if mounted:
                    fixture.declare()
                else:
                    fixture.target = fixture.root / '.cache/rust-build-local'
                fixture.launch_build(mounted=mounted)
                for fixture.revision in (1, 2, 3):
                    with self.assertRaisesRegex(RuntimeError, 'Active engine image changed'):
                        fixture.launch_build(drift=True, mounted=mounted)
                self.assertEqual(len(fixture.staged()), 4)
                # The refused image itself is accepted later, without a new build.
                self.assertEqual(fixture.launch_build(mounted=mounted), 0)
                self.assertEqual(len(fixture.builds), 4)
                self.assertEqual([p.read_bytes() for p in fixture.staged()], [b'IMAGE-3'])

    def test_volume_no_longer_writable_refuses_before_any_publication(self):
        """Read-only or below its reserve at the end is a refusal on all three paths."""
        fixture = self.fixture
        fixture.declare()
        _, state = fixture.prepare(mounted=True)
        before = (fixture.root / 'deploy/local-build.json').read_bytes()
        staged = fixture.staged()

        def freeze(*_args, **_kwargs):
            """Make the volume refuse writes from now on."""
            fixture.writable = False

        fixture.revision = 1
        runs = {
            'prepare': lambda: version.prepare(fixture.root, fixture.binary),
            'prepared-build': lambda: version.prepare_recorded(fixture.root, fixture.binary, state['binary_sha256'])}
        for name, run in runs.items():
            fixture.writable = True
            with self.subTest(path=name), fixture.doubles(mounted=True):
                with patch.object(version, 'verify_candidate', side_effect=freeze):
                    with self.assertRaisesRegex(PermissionError, 'delivery-evidence-not-writable'):
                        run()
                self.assertEqual(fixture.staged(), staged)
                self.assertEqual((fixture.root / 'deploy/local-build.json').read_bytes(), before)
        fixture.writable, fixture.during_build = True, freeze
        with self.assertRaisesRegex(PermissionError, 'delivery-evidence-not-writable'):
            fixture.build_sh(mounted=True)
        self.assertFalse((fixture.root / 'bin/built').exists())
        fixture.writable, fixture.during_build = True, None
        fixture.build_sh(mounted=True)
        self.assertEqual(fixture.prepare(mounted=True)[0].read_bytes(), b'IMAGE-1')

    def test_build_sh_holds_the_same_volume_and_directory(self):
        """A replaced receipt directory is refused, and both stay open meanwhile."""
        fixture = self.fixture
        fixture.declare()
        held = set()

        def observe(evidence):
            """List this process's descriptors, then replace the directory by name."""
            for name in os.listdir('/proc/self/fd'):
                with contextlib.suppress(OSError):
                    held.add(os.readlink('/proc/self/fd/' + name))
            self.assertLessEqual({str(fixture.volume), str(evidence)}, held)
            evidence.rename(evidence.with_name('moved'))
            evidence.mkdir()

        fixture.during_build = observe
        with self.assertRaisesRegex(ValueError, 'delivery-evidence-changed'):
            fixture.build_sh(mounted=True)
        self.assertFalse((fixture.root / 'bin/built').exists())

    def test_unknown_record_schema_keeps_the_external_requirement(self):
        """Numbering may ignore a record; the storage rule may not."""
        fixture = self.fixture
        fixture.declare()
        _, state = fixture.prepare(mounted=True)
        publish(fixture.root / 'deploy/local-build.json', json.dumps({**state, 'schema_version': 3}))
        fixture.policy.unlink()
        fixture.target = fixture.root / '.cache/rust-build-local'
        for run in (fixture.prepare, fixture.build_sh):
            with self.subTest(run=run.__name__), self.assertRaises(FileNotFoundError):
                run()
        self.assertEqual(len(fixture.builds), 1)
        self.assertFalse((fixture.root / '.cache').exists())

    def test_receipts_are_read_only_below_swarm_evidence(self):
        """Receipts moved elsewhere on the volume are not the recorded ones."""
        fixture = self.fixture
        fixture.declare()
        _, state = fixture.prepare(mounted=True)
        moved = fixture.volume / 'elsewhere'
        Path(state['evidence']).rename(moved)
        text = json.dumps(state).replace(state['evidence'], str(moved))
        publish(fixture.root / 'deploy/local-build.json', text)
        for path in (moved / 'build/result.json', moved / 'build/profile/result.json'):
            publish(path, path.read_text().replace(state['evidence'], str(moved)))
        with fixture.doubles(mounted=True):
            with self.assertRaisesRegex(ValueError, 'prepared-build-evidence-outside-source'):
                version._read_prepared(fixture.root, state['binary_sha256'])

    def test_retirement_reports_what_really_happened(self):
        """Volume gone: nothing written or removed. Last receipt lost: said as such."""
        for case, kept, message in (
                ('volume', True, 'Ancien candidat conservé'),
                ('receipt', False, 'Ancien candidat retiré, reçu final non écrit'),
                ('damaged', True, 'Ancien candidat conservé')):
            with self.subTest(case=case), tempfile.TemporaryDirectory(dir=fixture_area()) as area:
                fixture = Launcher(Path(area))
                fixture.declare()
                first, _ = fixture.prepare(mounted=True)
                fixture.revision = 1
                _, state = fixture.prepare(mounted=True)
                if case == 'damaged':
                    state['superseded'] = [{'artifact': str(first)}]
                    publish(fixture.root / 'deploy/local-build.json', json.dumps(state))

                def failing(path, value):
                    """Lose only the final retirement receipt."""
                    if case == 'receipt' and Path(path).name.endswith('-outcome.json'):
                        raise OSError('receipt write failed')
                    publish(path, value)

                errors = io.StringIO()
                with fixture.doubles(mounted=True):
                    fixture.writable = case != 'volume'
                    profile = version.native_builder(fixture.root).profile
                    with patch.object(profile, 'publish', failing), patch.object(local, 'SOURCE', fixture.root):
                        with contextlib.redirect_stderr(errors):
                            local.retire_accepted(fixture.binary, state)
                self.assertEqual(first.exists(), kept)
                self.assertIn(message, errors.getvalue())
                receipts = list(Path(state['evidence']).glob('superseded-*'))
                self.assertEqual(len(receipts), {'volume': 0, 'receipt': 1, 'damaged': 1}[case])

    def test_declaring_a_volume_defers_local_retirement(self):
        """Reusing a local delivery afterwards writes and removes nothing."""
        fixture = self.fixture
        fixture.target = fixture.root / '.cache/rust-build-local'
        fixture.launch_build(mounted=False)
        fixture.revision = 1
        with self.assertRaisesRegex(RuntimeError, 'Active engine image changed'):
            fixture.launch_build(drift=True, mounted=False)
        staged, receipts = fixture.staged(), set((fixture.root / '.cache').rglob('*'))
        fixture.declare()
        errors = io.StringIO()
        with contextlib.redirect_stderr(errors):
            self.assertEqual(fixture.launch_build(mounted=False), 0)
        self.assertIn('superseded-retirement-deferred', errors.getvalue())
        self.assertEqual((len(fixture.builds), fixture.staged()), (2, staged))
        self.assertEqual(set((fixture.root / '.cache').rglob('*')), receipts)
        fixture.revision, fixture.target = 2, fixture.volume / 'target'
        fixture.launch_build()
        self.assertEqual([p.read_bytes() for p in fixture.staged()], [b'IMAGE-2'])
        self.assertEqual(set((fixture.root / '.cache').rglob('*')), receipts)

    def test_candidates_of_both_managed_binaries_are_followed(self):
        """Switching between bin/swarm and bin/swarm-local forgets no file."""
        fixture = self.fixture
        fixture.declare()
        fixture.launch_build()
        fixture.revision = 1
        with self.assertRaisesRegex(RuntimeError, 'Active engine image changed'):
            fixture.launch_build(drift=True)
        other, fixture.binary = fixture.binary, fixture.binary.with_name('swarm')
        fixture.binary.write_bytes(b'INSTALLED')
        fixture.revision = 2
        fixture.launch_build()
        self.assertEqual([p.read_bytes() for p in fixture.staged()], [b'IMAGE-2'])
        self.assertEqual((other.read_bytes(), fixture.binary.read_bytes()), (b'INSTALLED',) * 2)

    def test_one_damaged_entry_does_not_protect_the_others(self):
        """Each superseded candidate gets its own outcome, in any order."""
        fixture = self.fixture
        fixture.declare()
        for fixture.revision in range(3):
            fixture.prepare(mounted=True)
        state = fixture.record()
        damaged, valid = state['superseded']
        del damaged['binary_sha256']
        state['superseded'] = [None, {'artifact': 7}, damaged, valid]
        publish(fixture.root / 'deploy/local-build.json', json.dumps(state))
        with fixture.doubles(mounted=True):
            rows = version.retire_superseded(fixture.root, fixture.binary, state)
        self.assertEqual([row['status'] for row in rows], ['retained'] * 3 + ['retired'])
        self.assertTrue(Path(damaged['artifact']).exists())
        self.assertFalse(Path(valid['artifact']).exists())

    def test_reader_arriving_during_the_last_check_keeps_the_candidate(self):
        """The lease is verified after the volume, immediately before removal."""
        fixture = self.fixture
        fixture.declare()
        first, _ = fixture.prepare(mounted=True)
        fixture.revision = 1
        _, state = fixture.prepare(mounted=True)
        contested = []

        def read():
            """Try to open the superseded candidate as another reader would."""
            try:
                os.close(os.open(first, os.O_RDONLY | os.O_NONBLOCK))
            except BlockingIOError:
                contested.append(True)

        with fixture.doubles(mounted=True):
            fixture.on_admission = read
            row, = version.retire_superseded(fixture.root, fixture.binary, state)
        self.assertTrue(contested)
        self.assertEqual((row['status'], first.exists()), ('retained', True))

    def test_low_local_space_does_not_block_the_cleanup(self):
        """Retirement frees local space, so it only needs the receipt volume."""
        fixture = self.fixture
        fixture.declare()
        first, _ = fixture.prepare(mounted=True)
        fixture.revision = 1
        _, state = fixture.prepare(mounted=True)
        fixture.local_space = False
        with fixture.doubles(mounted=True):
            row, = version.retire_superseded(fixture.root, fixture.binary, state)
        self.assertEqual((row['status'], first.exists()), ('retired', False))

    def test_kept_candidate_and_missing_receipt_are_both_reported(self):
        """One fact does not hide the other."""
        row = {'status': 'retained', 'candidate': 'c', 'reason': 'busy', 'receipt_error': 'disk full'}
        errors = io.StringIO()
        with patch.object(local, 'retire_superseded', return_value=[row]), contextlib.redirect_stderr(errors):
            local.retire_accepted(self.fixture.binary, {})
        self.assertIn('Ancien candidat conservé : c (busy)', errors.getvalue())
        self.assertIn('reçu final non écrit (disk full)', errors.getvalue())

    def test_refused_prepared_restart_leaves_no_temporary_copy(self):
        """A refusal before replacement removes the copy, not the recorded image."""
        fixture = self.fixture
        fixture.declare()
        _, state = fixture.prepare(mounted=True)
        staged = fixture.staged()
        for refusal, message in (('pair', 'pair refused'), ('stop', 'stop refused'), ('port', 'Port occupé')):
            with self.subTest(refusal=refusal):
                with self.assertRaisesRegex(RuntimeError, message):
                    fixture.launch_build(action=('restart', '--prepared-build', state['binary_sha256']), refusal=refusal)
                self.assertEqual(fixture.staged(), staged)
        self.assertEqual(fixture.binary.read_bytes(), b'INSTALLED')

    def test_deferred_retirement_ignores_files_already_gone(self):
        """A normal reuse after declaring a volume prints no false retention."""
        fixture = self.fixture
        fixture.target = fixture.root / '.cache/rust-build-local'
        fixture.launch_build(mounted=False)
        fixture.revision = 1
        fixture.launch_build(mounted=False)
        self.assertEqual(len(fixture.staged()), 1)
        fixture.declare()
        errors = io.StringIO()
        with contextlib.redirect_stderr(errors):
            self.assertEqual(fixture.launch_build(mounted=False), 0)
        self.assertEqual(errors.getvalue(), '')

    def test_error_after_removal_never_claims_a_retention(self):
        """The file is gone: only its durability is uncertain."""
        fixture = self.fixture
        fixture.declare()
        first, _ = fixture.prepare(mounted=True)
        fixture.revision = 1
        _, state = fixture.prepare(mounted=True)
        errors = io.StringIO()
        with fixture.doubles(mounted=True), patch.object(local, 'SOURCE', fixture.root):
            with patch.object(delivery_storage.os, 'fsync', side_effect=OSError('sync failed')):
                with contextlib.redirect_stderr(errors):
                    local.retire_accepted(fixture.binary, state)
        self.assertFalse(first.exists())
        self.assertIn('retiré, durabilité non confirmée', errors.getvalue())
        self.assertNotIn('conservé', errors.getvalue())

    def test_dual_failure_is_reported_without_any_command(self):
        """Both causes are shown; an opener argument is a credential and is not."""
        secret = 'http://127.0.0.1/login?ticket=SECRET'
        opener = local.subprocess.CalledProcessError(1, ['xdg-open', secret])
        text = local.refusal_text(BaseExceptionGroup('refusal and cleanup', [opener, ValueError('record damaged')]))
        self.assertEqual(text, 'commande externe en échec ; record damaged')
        self.assertEqual(local.refusal_text(RuntimeError('pair refused')), 'pair refused')

    def test_expired_command_is_reported_without_its_arguments(self):
        """A timeout is refused like any command failure, alone or in a group."""
        secret = 'http://127.0.0.1/login?ticket=SECRET'
        expired = local.subprocess.TimeoutExpired(['xdg-open', secret], 3)
        self.assertEqual(local.refusal_text(expired), 'commande externe sans réponse dans le délai')
        text = local.refusal_text(BaseExceptionGroup('refusal and cleanup', [expired, ValueError('record damaged')]))
        self.assertEqual(text, 'commande externe sans réponse dans le délai ; record damaged')
        # The real entry point: its first external command expires, nothing runs.
        errors = io.StringIO()
        argv = ['swarm_local.py', 'authority', 'install', '--admin', 'a', '--display', 'A']
        with patch.object(local.subprocess, 'run', side_effect=expired), patch.object(sys, 'argv', argv):
            with contextlib.redirect_stderr(errors), contextlib.redirect_stdout(io.StringIO()):
                with self.assertRaises(SystemExit) as stopped:
                    runpy.run_path(local.__file__, run_name='__main__')
        self.assertEqual(stopped.exception.code, 2)
        self.assertEqual(errors.getvalue(), 'Opération refusée : commande externe sans réponse dans le délai\n')

    def test_failure_after_replacement_does_not_read_the_record(self):
        """Once the copy is installed, the refusal handler has nothing to clean."""
        fixture = self.fixture
        publish(fixture.root / 'deploy/local-build.json', 'damaged')
        copy = fixture.binary.with_name('swarm-local.candidate-abcdefgh')
        with patch.object(local, 'SOURCE', fixture.root):
            handler = local.discard_on_refusal(copy)
            self.assertFalse(handler(RuntimeError, RuntimeError('browser failed'), None))
            copy.write_bytes(b'COPY')
            with self.assertRaises(BaseExceptionGroup):
                handler(RuntimeError, RuntimeError('pair refused'), None)
        self.assertTrue(copy.exists())

    def test_undeclared_volume_keeps_local_preparation_and_says_so(self):
        """A public clone without a declared volume still builds in its own cache."""
        fixture = self.fixture
        fixture.target = fixture.root / '.cache/rust-build-local'
        output = io.StringIO()
        with fixture.doubles(), contextlib.redirect_stdout(output):
            candidate, state = version.prepare(fixture.root, fixture.binary)
            self.assertEqual(version._read_prepared(fixture.root, state['binary_sha256'])[2], b'IMAGE-0')
        self.assertTrue(Path(state['evidence']).is_relative_to(fixture.root / '.cache/local-delivery'))
        self.assertNotIn('delivery_storage', state)
        self.assertIn('Aucun volume externe déclaré', output.getvalue())
        self.assertEqual(candidate.read_bytes(), b'IMAGE-0')

    def test_build_sh_refuses_an_absent_or_bypassed_volume(self):
        """`build.sh` obeys the same rule and leaves no output, receipt or build."""
        fixture = self.fixture
        fixture.declare()
        with self.assertRaisesRegex(FileNotFoundError, 'delivery-storage-mount-unavailable'):
            fixture.build_sh()
        with self.assertRaisesRegex(ValueError, 'delivery-target-outside-external-volume'):
            fixture.build_sh(mounted=True, target=fixture.root / '.cache/rust-build-local')
        fixture.policy.unlink()
        with self.assertRaises(FileNotFoundError):
            fixture.build_sh()
        fixture.untouched(self)

    def test_build_sh_keeps_receipts_on_the_volume_and_emits_the_candidate(self):
        """Control after a refusal: external receipts, requested output, no cache."""
        fixture = self.fixture
        fixture.declare()
        with self.assertRaises(FileNotFoundError):
            fixture.build_sh()
        output, error = fixture.build_sh(mounted=True)
        built = json.loads(output)
        self.assertEqual(len(fixture.builds), 1)
        self.assertTrue(fixture.builds[0].is_relative_to(fixture.volume / 'swarm-evidence'))
        self.assertTrue(Path(built['binary']).is_relative_to(fixture.builds[0]))
        self.assertEqual((fixture.root / 'bin/built').read_bytes(), b'IMAGE-0')
        self.assertFalse((fixture.root / '.cache').exists())
        self.assertEqual(error, '')

    def test_build_sh_without_declaration_keeps_the_local_cache_and_says_so(self):
        """Stdout stays machine-readable: the notice goes to stderr."""
        fixture = self.fixture
        output, error = fixture.build_sh(target=fixture.root / '.cache/rust-build-local')
        self.assertEqual(json.loads(output)['status'], 'VERIFIED_NATIVE_CANDIDATE')
        self.assertTrue(fixture.builds[0].is_relative_to(fixture.root / '.cache/local-delivery'))
        self.assertIn('Aucun volume externe déclaré', error)

    def test_probe_writes_only_in_its_area(self):
        """Both probe temporaries use the supplied area, never the system default."""
        area = self.fixture.volume / 'probe'
        area.mkdir()
        seen = []
        real = tempfile.TemporaryFile

        def temporary_file(*args, **kwargs):
            """Record the requested directory, then allocate normally."""
            seen.append(kwargs.get('dir'))
            return real(*args, **kwargs)

        def run(argv, **kwargs):
            """Record the disposable Root and the child's temporary directories."""
            seen.append(Path(argv[2]).parent)
            seen.extend(Path(kwargs['env'][name]) for name in ('TMPDIR', 'TMP', 'TEMP'))

        for supplied, expected in ((area, area), (None, self.fixture.home)):
            seen.clear()
            with contextlib.ExitStack() as stack:
                stack.enter_context(patch.object(version, 'fixture_area', return_value=self.fixture.home))
                stack.enter_context(patch.object(version.tempfile, 'TemporaryFile', temporary_file))
                stack.enter_context(patch.object(version.subprocess, 'run', run))
                stack.enter_context(patch.object(version.subprocess, 'Popen', side_effect=OSError('not started')))
                stack.enter_context(contextlib.redirect_stdout(io.StringIO()))
                with self.assertRaisesRegex(OSError, 'not started'):
                    version.verify_candidate(Path('candidate'), 'v0.1.1-dev.1', NOTES, probe_area=supplied)
            self.assertEqual(seen, [expected] * 5)


if __name__ == '__main__':
    unittest.main(verbosity=2)
