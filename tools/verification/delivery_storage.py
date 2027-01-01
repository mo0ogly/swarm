"""Workstation storage for managed delivery receipts and superseded staging."""
import contextlib
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import signal
import stat
import subprocess
import tempfile


def policy_declared():
    """Tell whether the operator policy entry exists, without guessing.

    Absence means that one component of the path is really missing. A closed
    directory, a dangling or looping parent link or an I/O error is not an
    absence: it raises `delivery-storage-policy-unreadable` with its cause. The
    entry itself may be dangling or malformed; it still declares a volume.
    """
    home = Path.home()
    policy = home/'.config/swarm/recipe-storage.json'
    try:
        for folder in (home, home/'.config', policy.parent):
            try:
                folder.lstat()
            except FileNotFoundError:
                return False
            folder.stat()
        try:
            policy.lstat()
        except FileNotFoundError:
            return False
        return True
    except OSError as error:
        raise ValueError(f'delivery-storage-policy-unreadable: {policy}') from error


def external_required(source, target=None, previous=None):
    """Tell whether delivery outputs must stay on the operator's external volume.

    Shared by swarm.sh and build.sh. True as soon as one fact says so: the
    operator policy is declared, the Cargo target is outside this checkout, or
    the preceding record was delivered externally. The caller then uses this
    guard, which refuses an absent, changed or full volume; there is no local
    fallback. False only keeps the historical in-checkout cache for a clone whose
    operator never declared a volume. An unreadable policy location raises. Reads
    metadata, writes nothing.
    """
    return (policy_declared()
            or target is not None and not target.is_relative_to(source.resolve())
            or bool(previous) and previous.get('delivery_storage') == 'external-v1')


def read_document(path):
    """Read one JSON object, or None when the file is missing.

    Other read errors propagate; a document that is not an object raises
    `delivery-record-invalid` instead of passing for an absent one.
    """
    try:
        document = json.loads(path.read_bytes())
    except FileNotFoundError:
        return None
    if not isinstance(document, dict):
        raise ValueError(f'delivery-record-invalid: {path}')
    return document


def recorded_delivery(source):
    """Return the last delivery record of this checkout, or None."""
    return read_document(source/'deploy/local-build.json')


def selected_target(source, explicit=None):
    """Resolve the Cargo target: explicit option, environment, setting, default."""
    settings = read_document(source/'deploy/local-web.json') or {}
    return Path(explicit or os.environ.get('SWARM_RUST_TARGET_DIR')
                or settings.get('rust_target_dir') or source/'.cache/rust-build-local').resolve()


def discard_candidate(source, candidate):
    """Remove a staged candidate unless the delivery record names it.

    An unreadable record raises and keeps the file: uncertainty never deletes
    the image that the record may point to.
    """
    record = recorded_delivery(source)
    if record is None or Path(record.get('artifact', '')) != candidate:
        candidate.unlink(missing_ok=True)


@contextlib.contextmanager
def held(source, path, *, writable=False, local_reserve=True):
    """Hold the admitted volume and one directory open; yield a recheck.

    The descriptors make an ordinary unmount fail while children run. The recheck
    admits the volume again and compares both directories with the held ones, so a
    caller can refuse before publishing. `writable` also requires, each time, write
    access and the free reserve; leave it off only to read retained receipts, and
    turn `local_reserve` off only for work that frees local space. This
    is no protection against a forced or lazy unmount between two checks.
    """
    mount, path = admitted_evidence(source, path, writable=writable, local_reserve=local_reserve)
    descriptors = []
    try:
        for folder in (mount, path):
            descriptors.append((folder, os.open(folder, os.O_RDONLY|os.O_DIRECTORY|os.O_NOFOLLOW)))

        def check():
            """Refuse a volume or directory that changed since it was opened."""
            admitted_evidence(source, path, writable=writable, local_reserve=local_reserve)
            for folder, descriptor in descriptors:
                if not os.path.samestat(os.fstat(descriptor), folder.stat()):
                    raise ValueError(f'delivery-evidence-changed: {folder}')

        check()
        yield check
    finally:
        for _, descriptor in descriptors:
            os.close(descriptor)


def admitted_evidence(source, path=None, *, writable=False, local_reserve=True):
    """Resolve the operator volume and validate receipt placement without writes.

    Return the configured mount and an existing evidence directory there.
    Missing settings, mount, ACL, identity or reserve refuse. Reading retained
    receipts checks the device but does not require a free-space reserve. Writing
    requires it on the volume and, unless `local_reserve` is off, on local disks.
    """
    policy = json.loads((Path.home()/'.config/swarm/recipe-storage.json').read_bytes())
    if (not isinstance(policy, dict)
            or set(policy) != {'schema_version', 'mountpoint', 'uuid', 'fstype', 'minimum_free_bytes'}
            or type(policy['schema_version']) is not int or policy['schema_version'] != 1
            or type(policy['minimum_free_bytes']) is not int or policy['minimum_free_bytes'] <= 0):
        raise ValueError('delivery-storage-policy-invalid')
    mount = Path(policy['mountpoint'])
    if mount == Path('/') or not mount.is_absolute() or mount.resolve() != mount:
        raise ValueError('delivery-storage-mount-invalid')
    result = subprocess.run(
        ['findmnt', '--json', '--mountpoint', str(mount), '--output', 'TARGET,UUID,FSTYPE,OPTIONS,MAJ:MIN'],
        capture_output=True, text=True, check=False)
    if result.returncode:
        raise FileNotFoundError(f'delivery-storage-mount-unavailable: {mount} (findmnt exit {result.returncode})')
    rows = json.loads(result.stdout).get('filesystems')
    if not isinstance(rows, list) or len(rows) != 1:
        raise ValueError('delivery-storage-mount-not-unique')
    row = rows[0]
    if (row['target'], row['uuid'], row['fstype']) != (str(mount), policy['uuid'], policy['fstype']):
        raise ValueError('delivery-storage-mount-identity-mismatch')
    path = mount/'swarm-evidence' if path is None else Path(path)
    if not path.is_relative_to(mount) or path == mount or path.resolve() != path:
        raise ValueError(f'delivery-evidence-outside-external-volume: {path}')
    volume = mount.stat()
    if (row['maj:min'] != f'{os.major(volume.st_dev)}:{os.minor(volume.st_dev)}'
            or volume.st_dev == Path('/').stat().st_dev or path.stat().st_dev != volume.st_dev
            or not path.is_dir()):
        raise ValueError(f'delivery-evidence-device-mismatch: {path}')
    if writable:
        if 'rw' not in row['options'].split(',') or not os.access(path, os.W_OK|os.X_OK, effective_ids=True):
            raise PermissionError(f'delivery-evidence-not-writable: {path}')
        for parent in (path, *path.parents):
            if parent.stat().st_mode & 0o022:
                raise PermissionError(f'delivery-evidence-ancestor-not-private: {parent}')
        for p in {Path('/'), source, mount} if local_reserve else {mount}:
            fs = os.statvfs(p)
            if fs.f_bavail * fs.f_frsize < policy['minimum_free_bytes']:
                raise OSError(f'delivery-storage-free-reserve: {p}')
    return mount, path


def create_evidence(source, target):
    """Create private delivery evidence with the admitted volume held open.

    The target must be beneath that volume. The builder separately verifies its
    exact registration and holds the target while Cargo executes. No fallback.
    """
    mount, base = admitted_evidence(source, writable=True)
    if not target.is_relative_to(mount) or target == mount:
        raise ValueError(f'delivery-target-outside-external-volume: {target}')
    fd = os.open(base, os.O_DIRECTORY|os.O_NOFOLLOW)
    try:
        if not os.path.samestat(os.fstat(fd), base.stat()):
            raise ValueError('delivery-evidence-parent-changed')
        # Use a dirfd-bound path so even a mount-name race cannot allocate locally.
        bound = Path('/proc/self/fd')/str(fd)
        return base/Path(tempfile.mkdtemp(prefix='rust-', dir=bound)).name
    finally:
        os.close(fd)


def frozen_path(root, output, digest):
    """Put external delivery images in their receipt; preserve legacy local callers."""
    if output.is_relative_to(root):
        return root/'.cache/rust-migration-binaries'/('swarm-rust-'+digest)
    admitted_evidence(root, output, writable=True)
    return output/('swarm-rust-'+digest)


def protected_candidate(source, candidate):
    """Check current configured and prepared pointers in registered worktrees."""
    listing = subprocess.check_output(
        ['git','-C',str(source),'worktree','list','--porcelain','-z'], text=True)
    roots = (Path(item[9:]) for item in listing.split(chr(0)) if item.startswith('worktree '))
    for root in roots:
        for name,key in (('local-web.json','binary'),('local-build.json','artifact')):
            document = read_document(root/'deploy'/name)
            text = document.get(key) if document else None
            if isinstance(text,str) and text and (root/text).resolve() == candidate.resolve():
                return True
    return False


def staged_candidate(binary, path):
    """Tell whether a path is a launcher candidate staged beside this binary.

    Both managed names count: bin/swarm and bin/swarm-local share one record.
    """
    names = '|'.join(re.escape(name) for name in sorted({binary.name, 'swarm', 'swarm-local'}))
    return path.parent == binary.parent and re.fullmatch(f'({names})[.]candidate-[a-z0-9_]{{8}}', path.name) is not None


def unretired(binary, record):
    """List the staged candidates that a replaced record still answers for.

    The new record carries this list, so a candidate refused after publication is
    not forgotten: the next accepted delivery retires them all. Entries whose file
    is gone are dropped, which bounds the list. Reads metadata, removes nothing.
    """
    rows = {}
    older = (record or {}).get('superseded')
    for entry in [record, *(older if isinstance(older, list) else [])]:
        artifact = entry.get('artifact') if isinstance(entry, dict) else None
        if isinstance(artifact, str) and staged_candidate(binary, Path(artifact)) and os.path.lexists(artifact):
            rows.setdefault(artifact, {key: entry[key] for key in (
                'artifact', 'binary_sha256', 'evidence', 'build_result', 'delivery_storage') if key in entry})
    return list(rows.values())


def retire_previous(source, binary, previous, current, publish):
    """Retire one superseded candidate that its frozen image can restore.

    Call it once the successor is accepted, under the launcher lock. The image is
    read from the external receipts, or from the checkout cache for a local one.
    Keep any candidate that is changed, protected, busy or not restorable. For an
    external successor its receipt directory stays open, and is checked again
    before each write and before the removal; an unavailable volume keeps the
    candidate and writes nothing. Return the outcome: `status` says whether the file
    was removed, `reason` why not, and `receipt_error` that the final receipt is
    missing. Return None for a file already gone, the current candidate or a path
    that is no staged candidate of this checkout.
    """
    if not isinstance(previous, dict) or not isinstance(previous.get('artifact'), str):
        return {'previous': previous, 'candidate': None, 'status': 'retained', 'reason': 'superseded-entry-invalid'}
    path = Path(previous['artifact'])
    if path == Path(current['artifact']) or not staged_candidate(binary, path) or not os.path.lexists(path):
        return None
    receipts = Path(current['evidence'])
    label = 'superseded-'+path.name.rpartition('-')[2]
    report = {'previous': previous, 'candidate': str(path), 'status': 'retained'}
    hold = (held(source, receipts, writable=True, local_reserve=False) if current.get('delivery_storage') == 'external-v1'
            else contextlib.nullcontext(lambda: None))
    with contextlib.ExitStack() as stack:
        try:
            recheck = stack.enter_context(hold)
        except (OSError, ValueError) as error:
            report['reason'] = str(error)
            return report
        _retire(source, path, previous, current, publish, recheck, receipts/(label+'-prepared.json'), report)
        try:
            recheck()
            publish(receipts/(label+'-outcome.json'), json.dumps(report, indent=2)+'\n')
        except (OSError, ValueError) as error:
            report['receipt_error'] = str(error)
    return report


def _retire(source, path, previous, current, publish, recheck, receipt, report):
    """Verify, record and remove one candidate; describe the result in `report`.

    Any error is confined to this candidate. After the removal it is an uncertain
    durability, never a retention. The lease check comes last, so a reader that
    arrives during the volume check still keeps the file.
    """
    removed = False
    try:
        if not re.fullmatch('[0-9a-f]{64}', previous['binary_sha256']):
            raise ValueError('superseded-archive-hash-invalid')
        name = 'swarm-rust-'+previous['binary_sha256']
        if previous.get('delivery_storage') == 'external-v1':
            evidence = Path(previous['evidence']).resolve()
            admitted_evidence(source, evidence)
            step = previous.get('build_result', 'build')
            if step not in ('build','corrected-number'):
                raise ValueError('superseded-build-result-invalid')
            frozen = evidence/step/'profile'/name
            device = evidence.stat().st_dev
        else:
            frozen = source.resolve()/'.cache/rust-migration-binaries'/name
            device = source.stat().st_dev
        with frozen.open('rb') as stream:
            digest = hashlib.file_digest(stream, 'sha256').hexdigest()
        if frozen.resolve() != frozen or frozen.stat().st_dev != device or digest != previous['binary_sha256']:
            raise ValueError('superseded-archive-mismatch')
        report['restorable_from'] = str(frozen)
        s = path.lstat()
        if not stat.S_ISREG(s.st_mode) or s.st_uid != os.getuid() or s.st_nlink != 1:
            raise ValueError('superseded-candidate-not-owned')
        identity = (s.st_dev, s.st_ino,s.st_size,s.st_mtime_ns,s.st_ctime_ns)
        with path.open('rb') as stream:
            if hashlib.file_digest(stream, 'sha256').hexdigest() != digest:
                raise ValueError('superseded-candidate-hash-mismatch')
        recheck()
        publish(receipt, json.dumps({**report, 'status':'verified-before-removal'}, indent=2)+'\n')
        if protected_candidate(source, path):
            raise ValueError('superseded-candidate-referenced-by-worktree')
        fd = os.open(path, os.O_RDWR|os.O_NOFOLLOW|os.O_NONBLOCK)
        broken = []
        handler = signal.signal(signal.SIGIO, lambda *_: broken.append(True))
        try:
            fcntl.fcntl(fd, fcntl.F_SETLEASE, fcntl.F_WRLCK)
            recheck()
            for actual in (os.fstat(fd),path.lstat()):
                if (actual.st_dev,actual.st_ino,actual.st_size,actual.st_mtime_ns,actual.st_ctime_ns) != identity:
                    raise ValueError('superseded-candidate-changed')
            if (json.loads((source/'deploy/local-build.json').read_bytes()) != current
                    or broken or fcntl.fcntl(fd, fcntl.F_GETLEASE) != fcntl.F_WRLCK):
                raise ValueError('superseded-candidate-still-in-use')
            path.unlink()
            removed = True
            parent = os.open(path.parent, os.O_DIRECTORY)
            try:os.fsync(parent)
            finally:os.close(parent)
        finally:
            os.close(fd)
            signal.signal(signal.SIGIO, handler)
        report['status'] = 'retired'
    except Exception as error:
        report.update(status='retirement-durability-unknown' if removed else 'retained',
                      reason=str(error) or type(error).__name__)
