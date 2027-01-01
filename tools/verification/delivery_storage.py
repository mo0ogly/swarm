"""Workstation storage for managed delivery receipts and superseded staging."""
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


def external_required(source, target=None, previous=None):
    """Tell whether delivery outputs must stay on the operator's external volume.

    Shared by swarm.sh and build.sh. True as soon as one fact says so: the
    operator policy entry exists (even a dangling link, unreadable or malformed
    document), the Cargo target is outside this checkout, or the preceding
    record was delivered externally. The caller then uses this guard, which
    refuses an absent, changed or full volume; there is no local fallback. False
    only keeps the historical in-checkout cache for a clone whose operator never
    declared a volume. Reads metadata, writes nothing.
    """
    return (os.path.lexists(Path.home()/'.config/swarm/recipe-storage.json')
            or target is not None and not target.is_relative_to(source.resolve())
            or bool(previous) and previous.get('delivery_storage') == 'external-v1')


def admitted_evidence(source, path=None, *, writable=False):
    """Resolve the operator volume and validate receipt placement without writes.

    Return the configured mount and an existing evidence directory there.
    Missing settings, mount, ACL, identity or reserve refuse. Reading retained
    receipts checks the device but does not require a free-space reserve.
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
        for p in {Path('/'), source, mount}:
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
            try:
                document = json.loads((root/'deploy'/name).read_bytes())
            except FileNotFoundError:
                continue
            text = document.get(key)
            if isinstance(text,str) and text and (root/text).resolve() == candidate:
                return True
    return False


def retire_previous(source, binary, previous, current, publish):
    """Retire only the preceding candidate owned by this format after commit.

    Publish an external restoration receipt before unlinking. Keep legacy,
    changed, protected or busy candidates. Caller holds the launcher lock.
    A filesystem error after unlink is recorded as an uncertain retirement.
    """
    if not previous or previous.get('delivery_storage') != 'external-v1':
        return
    path = Path(previous['artifact'])
    if (path == Path(current['artifact']) or path == binary or path.parent != binary.parent
            or not re.fullmatch(re.escape(binary.name)+r'[.]candidate-[a-z0-9_]{8}', path.name)):
        return
    receipt = Path(current['evidence'])/'superseded-prepared.json'
    report = {'previous': previous, 'candidate': str(path), 'status': 'retained'}
    removed = False
    try:
        evidence = Path(previous['evidence']).resolve()
        admitted_evidence(source, evidence)
        step = previous.get('build_result', 'build')
        if step not in ('build','corrected-number'):
            raise ValueError('superseded-build-result-invalid')
        if not re.fullmatch('[0-9a-f]{64}', previous['binary_sha256']):
            raise ValueError('superseded-archive-hash-invalid')
        frozen = evidence/step/'profile'/('swarm-rust-'+previous['binary_sha256'])
        with frozen.open('rb') as stream:
            digest = hashlib.file_digest(stream, 'sha256').hexdigest()
        if frozen.resolve() != frozen or frozen.stat().st_dev != evidence.stat().st_dev or digest != previous['binary_sha256']:
            raise ValueError('superseded-archive-mismatch')
        report['restorable_from'] = str(frozen)
        s = path.lstat()
        if not stat.S_ISREG(s.st_mode) or s.st_uid != os.getuid() or s.st_nlink != 1:
            raise ValueError('superseded-candidate-not-owned')
        identity = (s.st_dev, s.st_ino,s.st_size,s.st_mtime_ns,s.st_ctime_ns)
        with path.open('rb') as stream:
            if hashlib.file_digest(stream, 'sha256').hexdigest() != digest:
                raise ValueError('superseded-candidate-hash-mismatch')
        publish(receipt, json.dumps({**report, 'status':'verified-before-removal'}, indent=2)+'\n')
        if protected_candidate(source, path):
            raise ValueError('superseded-candidate-referenced-by-worktree')
        fd = os.open(path, os.O_RDWR|os.O_NOFOLLOW|os.O_NONBLOCK)
        broken = []
        handler = signal.signal(signal.SIGIO, lambda *_: broken.append(True))
        try:
            fcntl.fcntl(fd, fcntl.F_SETLEASE, fcntl.F_WRLCK)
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
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        report.update(status='retirement-durability-unknown' if removed else 'retained', reason=str(error))
    publish(receipt.with_name('superseded-outcome.json'), json.dumps(report, indent=2)+'\n')
